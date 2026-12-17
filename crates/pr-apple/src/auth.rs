//! Apple type 33 认证核心：RSA1 信封与 SRP-6a（SHA-512 / PBKDF2）（M0-3）。
//!
//! 遵循 `docs/PLAN.md`：
//! - 包装密钥：`SHA256(K)[0:16]`
//! - SRP-6a 群参数通过 `Srp6aParams` 显式传入（连真机前需以 RFC 5054 4096-bit 群或抓包向量校验）。
//! - 仅使用 MIT/Apache-2.0 RustCrypto 库（`sha2`、`pbkdf2`、`num-bigint`、`rsa`）。

use num_bigint::BigUint;
use pr_core::{CoreError, Result};
use rand::RngCore;
use rsa::pkcs8::DecodePublicKey;
use rsa::Oaep;
use rsa::RsaPublicKey;
use sha2::{Digest, Sha256, Sha512};

/// RSA1 信封魔数标识。
pub const RSA1_MAGIC: u32 = 0x5253_4131; // "RSA1"

/// SRP-6a 会话参数。
#[derive(Debug, Clone)]
pub struct Srp6aParams {
    /// 安全素数模数 N（大端字节）。
    pub modulus_n: BigUint,
    /// 生成元 g（Apple 屏幕共享使用 g=5）。
    pub generator_g: BigUint,
    /// PBKDF2-HMAC-SHA512 迭代次数。
    pub pbkdf2_iterations: u32,
}

/// 将 `BigUint` 编码为固定长度 `byte_len` 的大端字节（左侧补零）。
pub fn pad_be(value: &BigUint, byte_len: usize) -> Result<Vec<u8>> {
    let raw = value.to_bytes_be();
    if raw.len() > byte_len {
        return Err(CoreError::Protocol(format!(
            "BigUint length {} exceeds target pad length {}",
            raw.len(),
            byte_len
        )));
    }
    let mut out = vec![0u8; byte_len];
    out[byte_len - raw.len()..].copy_from_slice(&raw);
    Ok(out)
}

/// 派生 Apple 记录层/会话包装密钥：`SHA256(K)[0:16]`。
pub fn derive_wrap_key(session_key_k: &[u8]) -> [u8; 16] {
    let digest = Sha256::digest(session_key_k);
    let mut key = [0u8; 16];
    key.copy_from_slice(&digest[..16]);
    key
}

/// PBKDF2-HMAC-SHA512 口令拉伸。
pub fn derive_password_key(password: &[u8], salt: &[u8], iterations: u32) -> Result<[u8; 64]> {
    if iterations == 0 {
        return Err(CoreError::Protocol("PBKDF2 iterations must be > 0".into()));
    }
    let mut out = [0u8; 64];
    pbkdf2::pbkdf2_hmac::<Sha512>(password, salt, iterations, &mut out);
    Ok(out)
}

/// 计算 SRP-6a 乘子参数 `k = SHA512(PAD(N) || PAD(g))`。
pub fn compute_multiplier_k(params: &Srp6aParams) -> Result<BigUint> {
    let n_len = params.modulus_n.to_bytes_be().len();
    let n_pad = pad_be(&params.modulus_n, n_len)?;
    let g_pad = pad_be(&params.generator_g, n_len)?;

    let mut hasher = Sha512::new();
    hasher.update(&n_pad);
    hasher.update(&g_pad);
    Ok(BigUint::from_bytes_be(&hasher.finalize()))
}

/// 计算私有密钥因子 `x = SHA512(salt || SHA512(username || ":" || password_key))`。
pub fn compute_x(salt: &[u8], username: &str, password_key: &[u8]) -> BigUint {
    let mut inner = Sha512::new();
    inner.update(username.as_bytes());
    inner.update(b":");
    inner.update(password_key);
    let inner_hash = inner.finalize();

    let mut outer = Sha512::new();
    outer.update(salt);
    outer.update(inner_hash);
    BigUint::from_bytes_be(&outer.finalize())
}

/// 计算随机扰动参数 `u = SHA512(PAD(A) || PAD(B))`。
pub fn compute_u(a_pub: &BigUint, b_pub: &BigUint, n_len: usize) -> Result<BigUint> {
    let a_pad = pad_be(a_pub, n_len)?;
    let b_pad = pad_be(b_pub, n_len)?;

    let mut hasher = Sha512::new();
    hasher.update(&a_pad);
    hasher.update(&b_pad);
    Ok(BigUint::from_bytes_be(&hasher.finalize()))
}

/// 客户端 SRP-6a 状态机（已完成 A 生成，等待服务端 B/salt 完成共享密钥与 M1/M2 校验）。
#[derive(Debug, Clone)]
pub struct Srp6aClient {
    params: Srp6aParams,
    a_priv: BigUint,
    a_pub: BigUint,
}

impl Srp6aClient {
    /// 生成客户端随机临时私钥 `a` 并计算公钥 `A = g^a mod N`。
    pub fn new_random(params: Srp6aParams) -> Self {
        let mut a_bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut a_bytes);
        let a_priv = BigUint::from_bytes_be(&a_bytes);
        Self::with_ephemeral(params, a_priv)
    }

    /// 使用指定临时私钥 `a` 创建（供确定性测试向量使用）。
    pub fn with_ephemeral(params: Srp6aParams, a_priv: BigUint) -> Self {
        let a_pub = params.generator_g.modpow(&a_priv, &params.modulus_n);
        Self {
            params,
            a_priv,
            a_pub,
        }
    }

    pub fn public_a(&self) -> &BigUint {
        &self.a_pub
    }

    /// 计算共享秘密 `S`、`K = SHA512(PAD(S))`、包装密钥 `SHA256(K)[0:16]` 以及客户端证据 `M1`。
    pub fn process_challenge(
        &self,
        username: &str,
        password: &[u8],
        salt: &[u8],
        b_pub: &BigUint,
    ) -> Result<Srp6aSessionProof> {
        let n = &self.params.modulus_n;
        let g = &self.params.generator_g;
        let n_len = n.to_bytes_be().len();

        // 安全检查：B mod N != 0
        if (b_pub % n) == BigUint::from(0u8) {
            return Err(CoreError::Auth("SRP-6a aborted: server B mod N == 0".into()));
        }

        let u = compute_u(&self.a_pub, b_pub, n_len)?;
        if u == BigUint::from(0u8) {
            return Err(CoreError::Auth("SRP-6a aborted: u == 0".into()));
        }

        let k = compute_multiplier_k(&self.params)?;
        let pw_key = derive_password_key(password, salt, self.params.pbkdf2_iterations)?;
        let x = compute_x(salt, username, &pw_key);

        // base = (B - k * g^x) mod N，避免 BigUint 下溢先加 N 的整数倍
        let v = g.modpow(&x, n);
        let kv = (&k * &v) % n;
        let base = if b_pub >= &kv {
            (b_pub - &kv) % n
        } else {
            (b_pub + n - &kv) % n
        };

        let exp = &self.a_priv + &u * &x;
        let s = base.modpow(&exp, n);
        let s_pad = pad_be(&s, n_len)?;
        let session_key_k = Sha512::digest(&s_pad).to_vec();
        let wrap_key = derive_wrap_key(&session_key_k);

        let m1 = compute_m1(
            n,
            g,
            username,
            salt,
            &self.a_pub,
            b_pub,
            &session_key_k,
        )?;
        let expected_m2 = compute_m2(&self.a_pub, &m1, &session_key_k, n_len)?;

        Ok(Srp6aSessionProof {
            session_key_k,
            wrap_key,
            m1,
            expected_m2,
        })
    }
}

/// SRP-6a 客户端计算出的密钥材料与双向证明。
#[derive(Debug, Clone)]
pub struct Srp6aSessionProof {
    pub session_key_k: Vec<u8>,
    pub wrap_key: [u8; 16],
    pub m1: [u8; 64],
    pub expected_m2: [u8; 64],
}

impl Srp6aSessionProof {
    /// 常量时间校验服务端返回的 `M2`。
    pub fn verify_server_m2(&self, server_m2: &[u8]) -> Result<()> {
        if constant_time_eq(&self.expected_m2, server_m2) {
            Ok(())
        } else {
            Err(CoreError::Auth(
                "SRP-6a server M2 verification failed".into(),
            ))
        }
    }
}

/// 计算 `M1 = SHA512( (H(N) xor H(g)) || H(I) || salt || PAD(A) || PAD(B) || K )`。
pub fn compute_m1(
    n: &BigUint,
    g: &BigUint,
    username: &str,
    salt: &[u8],
    a_pub: &BigUint,
    b_pub: &BigUint,
    session_key_k: &[u8],
) -> Result<[u8; 64]> {
    let n_len = n.to_bytes_be().len();
    let h_n = Sha512::digest(pad_be(n, n_len)?);
    let h_g = Sha512::digest(pad_be(g, n_len)?);
    let mut h_xor = [0u8; 64];
    for i in 0..64 {
        h_xor[i] = h_n[i] ^ h_g[i];
    }

    let h_i = Sha512::digest(username.as_bytes());
    let mut hasher = Sha512::new();
    hasher.update(h_xor);
    hasher.update(h_i);
    hasher.update(salt);
    hasher.update(pad_be(a_pub, n_len)?);
    hasher.update(pad_be(b_pub, n_len)?);
    hasher.update(session_key_k);

    let mut out = [0u8; 64];
    out.copy_from_slice(&hasher.finalize());
    Ok(out)
}

/// 计算 `M2 = SHA512(PAD(A) || M1 || K)`。
pub fn compute_m2(
    a_pub: &BigUint,
    m1: &[u8],
    session_key_k: &[u8],
    n_len: usize,
) -> Result<[u8; 64]> {
    let mut hasher = Sha512::new();
    hasher.update(pad_be(a_pub, n_len)?);
    hasher.update(m1);
    hasher.update(session_key_k);

    let mut out = [0u8; 64];
    out.copy_from_slice(&hasher.finalize());
    Ok(out)
}

/// 构造 `RSA1` 信封帧（用于封装加密载荷，总格式：`RSA1` + u32_be(len) + ciphertext）。
pub fn frame_rsa1_envelope(ciphertext: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + ciphertext.len());
    buf.extend_from_slice(&RSA1_MAGIC.to_be_bytes());
    buf.extend_from_slice(&(ciphertext.len() as u32).to_be_bytes());
    buf.extend_from_slice(ciphertext);
    buf
}

/// 解析 `RSA1` 信封帧。
pub fn parse_rsa1_envelope(frame: &[u8]) -> Result<&[u8]> {
    if frame.len() < 8 {
        return Err(CoreError::Protocol("RSA1 envelope too short".into()));
    }
    let magic = u32::from_be_bytes(frame[0..4].try_into().unwrap());
    if magic != RSA1_MAGIC {
        return Err(CoreError::Protocol(format!(
            "unexpected RSA1 magic: {magic:#x}"
        )));
    }
    let len = u32::from_be_bytes(frame[4..8].try_into().unwrap()) as usize;
    if frame.len() != 8 + len {
        return Err(CoreError::Protocol(format!(
            "RSA1 envelope length mismatch: header={len}, actual={}",
            frame.len() - 8
        )));
    }
    Ok(&frame[8..])
}

/// 使用服务端 DER/SPKI RSA 公钥执行 OAEP-SHA256 加密并封装为 RSA1 信封。
pub fn encrypt_rsa1_oaep_sha256(spki_der: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let pub_key = RsaPublicKey::from_public_key_der(spki_der)
        .map_err(|e| CoreError::Protocol(format!("invalid RSA SPKI DER public key: {e}")))?;
    let padding = Oaep::new::<Sha256>();
    let ciphertext = pub_key
        .encrypt(&mut rand::thread_rng(), padding, plaintext)
        .map_err(|e| CoreError::Protocol(format!("RSA OAEP encryption failed: {e}")))?;
    Ok(frame_rsa1_envelope(&ciphertext))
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

    /// RFC 3526 / 标准小素数仅用于校验 SRP-6a 代数一致性（client S == server S，M1/M2 对称）。
    #[test]
    fn srp6a_client_and_server_agree_on_secret_and_m2() {
        // Safe prime N = 2*q + 1 = 1019 (q = 509 is prime), g = 2
        let n = BigUint::from(1019u32);
        let g = BigUint::from(2u32);
        let params = Srp6aParams {
            modulus_n: n.clone(),
            generator_g: g.clone(),
            pbkdf2_iterations: 10,
        };
        let n_len = n.to_bytes_be().len();

        let username = "tester";
        let password = b"secret-pass";
        let salt = b"0123456789abcdef";

        // Server side verifier v = g^x mod N
        let pw_key = derive_password_key(password, salt, params.pbkdf2_iterations).unwrap();
        let x = compute_x(salt, username, &pw_key);
        let v = g.modpow(&x, &n);
        let k = compute_multiplier_k(&params).unwrap();

        let b_priv = BigUint::from(313u32);
        let b_pub = (&k * &v + g.modpow(&b_priv, &n)) % &n;

        // Client side
        let a_priv = BigUint::from(199u32);
        let client = Srp6aClient::with_ephemeral(params, a_priv);
        let proof = client
            .process_challenge(username, password, salt, &b_pub)
            .unwrap();

        // Server computes S = (A * v^u)^b mod N
        let u = compute_u(client.public_a(), &b_pub, n_len).unwrap();
        let s_server = (client.public_a() * v.modpow(&u, &n) % &n).modpow(&b_priv, &n);
        let k_server = Sha512::digest(pad_be(&s_server, n_len).unwrap()).to_vec();

        assert_eq!(proof.session_key_k, k_server);
        assert_eq!(proof.wrap_key, derive_wrap_key(&k_server));

        let m2_server = compute_m2(client.public_a(), &proof.m1, &k_server, n_len).unwrap();
        proof.verify_server_m2(&m2_server).unwrap();
        assert!(proof.verify_server_m2(&[0u8; 64]).is_err());
    }

    #[test]
    fn rsa1_envelope_roundtrip() {
        let payload = b"encrypted-credential-block";
        let framed = frame_rsa1_envelope(payload);
        assert_eq!(parse_rsa1_envelope(&framed).unwrap(), payload);
        assert!(parse_rsa1_envelope(&framed[..framed.len() - 1]).is_err());
    }

    #[test]
    fn wrap_key_is_first_16_bytes_of_sha256() {
        let k = b"example-shared-key";
        let wk = derive_wrap_key(k);
        assert_eq!(wk.len(), 16);
        assert_eq!(wk[..], Sha256::digest(k)[..16]);
    }
}
