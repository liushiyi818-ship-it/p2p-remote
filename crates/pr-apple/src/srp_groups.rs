//! 经核验的 RFC 5054 Appendix A SRP-6a 安全素数群参数（4096-bit, `g = 5`）。
//!
//! 来源：IETF RFC 5054 Appendix A（`2^4096 - 2^4032 - 1 + 2^64 * { [2^3966 pi] + 240904 }`）。

use num_bigint::BigUint;

use crate::auth::Srp6aParams;

/// RFC 5054 4096-bit 群生成元 `g = 5`。
pub const RFC5054_4096_GENERATOR_G: u32 = 5;

/// RFC 5054 4096-bit 安全素数 `N`（1024 个十六进制字符 / 512 字节）。
pub const RFC5054_4096_MODULUS_HEX: &str = concat!(
    "ffffffffffffffffc90fdaa22168c234c4c6628b80dc1cd129024e088a67cc74",
    "020bbea63b139b22514a08798e3404ddef9519b3cd3a431b302b0a6df25f1437",
    "4fe1356d6d51c245e485b576625e7ec6f44c42e9a637ed6b0bff5cb6f406b7ed",
    "ee386bfb5a899fa5ae9f24117c4b1fe649286651ece45b3dc2007cb8a163bf05",
    "98da48361c55d39a69163fa8fd24cf5f83655d23dca3ad961c62f356208552bb",
    "9ed529077096966d670c354e4abc9804f1746c08ca18217c32905e462e36ce3b",
    "e39e772c180e86039b2783a2ec07a28fb5c55df06f4c52c9de2bcbf695581718",
    "3995497cea956ae515d2261898fa051015728e5a8aaac42dad33170d04507a33",
    "a85521abdf1cba64ecfb850458dbef0a8aea71575d060c7db3970f85a6e1e4c7",
    "abf5ae8cdb0933d71e8c94e04a25619dcee3d2261ad2ee6bf12ffa06d98a0864",
    "d87602733ec86a64521f2b18177b200cbbe117577a615d6c770988c0bad946e2",
    "08e24fa074e5ab3143db5bfce0fd108e4b82d120a92108011a723c12a787e6d7",
    "88719a10bdba5b2699c327186af4e23c1a946834b6150bda2583e9ca2ad44ce8",
    "dbbbc2db04de8ef92e8efc141fbecaa6287c59474e6bc05d99b2964fa090c3a2",
    "233ba186515be7ed1f612970cee2d7afb81bdd762170481cd0069127d5b05aa9",
    "93b4ea988d8fddc186ffb7dc90a6c08f4df435c934063199ffffffffffffffff",
);

/// 返回 RFC 5054 4096-bit 模数 `N`。
pub fn rfc5054_4096_modulus() -> BigUint {
    BigUint::parse_bytes(RFC5054_4096_MODULUS_HEX.as_bytes(), 16)
        .expect("RFC 5054 4096-bit hex constant must be valid")
}

impl Srp6aParams {
    /// 使用经核验的 RFC 5054 4096-bit 群（`g = 5`）构造 Apple type 33 SRP-6a 参数。
    pub fn rfc5054_4096(pbkdf2_iterations: u32) -> Self {
        Self {
            modulus_n: rfc5054_4096_modulus(),
            generator_g: BigUint::from(RFC5054_4096_GENERATOR_G),
            pbkdf2_iterations,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{
        compute_m2, compute_multiplier_k, compute_u, compute_x, derive_password_key,
        derive_wrap_key, pad_be, Srp6aClient,
    };
    use sha2::{Digest, Sha512};

    #[test]
    fn rfc5054_4096_modulus_is_512_bytes_and_g_is_5() {
        let params = Srp6aParams::rfc5054_4096(100);
        assert_eq!(params.modulus_n.to_bytes_be().len(), 512);
        assert_eq!(params.modulus_n.bits(), 4096);
        assert_eq!(params.generator_g, BigUint::from(5u32));
    }

    #[test]
    fn srp6a_4096_bit_client_and_server_agree_on_keys_and_m2() {
        let params = Srp6aParams::rfc5054_4096(10);
        let n = &params.modulus_n;
        let g = &params.generator_g;
        let n_len = 512usize;

        let username = "mac-tester";
        let password = b"apple-lan-password";
        let salt = b"0123456789abcdef";

        let pw_key = derive_password_key(password, salt, params.pbkdf2_iterations).unwrap();
        let x = compute_x(salt, username, &pw_key);
        let v = g.modpow(&x, n);
        let k = compute_multiplier_k(&params).unwrap();

        let b_priv = BigUint::from(0x0123_4567_89ab_cdefu64);
        let b_pub = (&k * &v + g.modpow(&b_priv, n)) % n;

        let a_priv = BigUint::from(0xfedc_ba98_7654_3210u64);
        let client = Srp6aClient::with_ephemeral(params.clone(), a_priv);
        let proof = client
            .process_challenge(username, password, salt, &b_pub)
            .unwrap();

        let u = compute_u(client.public_a(), &b_pub, n_len).unwrap();
        let s_server = (client.public_a() * v.modpow(&u, n) % n).modpow(&b_priv, n);
        let k_server = Sha512::digest(pad_be(&s_server, n_len).unwrap()).to_vec();

        assert_eq!(proof.session_key_k, k_server);
        assert_eq!(proof.wrap_key, derive_wrap_key(&k_server));

        let m2_server = compute_m2(client.public_a(), &proof.m1, &k_server, n_len).unwrap();
        proof.verify_server_m2(&m2_server).unwrap();
    }
}
