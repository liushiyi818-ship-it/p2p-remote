//! 首次连接 RSA 公钥 TOFU 固定（M0-4）。
//!
//! 每次连接 Apple 屏幕共享服务端时，记录其 RSA 公钥（DER/SPKI）的 SHA-256 指纹。
//! 若同一 `host:port` 的指纹发生变化，立即返回 `CoreError::Auth` 告警，防止中间人替换公钥。

use std::collections::BTreeMap;
use std::path::Path;

use pr_core::{CoreError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 单条主机公钥记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyEntry {
    pub fingerprint_sha256: String,
    pub first_seen_unix: u64,
    pub last_seen_unix: u64,
}

/// 校验结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    /// 首次连接，已自动信任并写入本地 known_hosts。
    TrustedNew { fingerprint: String },
    /// 与已固定的指纹一致。
    TrustedMatch { fingerprint: String },
}

/// 本地 known_hosts JSON 存储。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct KnownHostsStore {
    pub hosts: BTreeMap<String, HostKeyEntry>,
}

/// 计算公钥字节的 SHA-256 十六进制指纹（小写）。
pub fn compute_fingerprint_sha256(public_key_der: &[u8]) -> String {
    let digest = Sha256::digest(public_key_der);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn host_key_id(host: &str, port: u16) -> String {
    format!("{}:{}", host.trim().to_ascii_lowercase(), port)
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl KnownHostsStore {
    /// 从文件加载 known_hosts；文件不存在时返回空存储。
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| CoreError::Protocol(format!("invalid known_hosts JSON: {e}")))
    }

    /// 持久化到文件（若父目录不存在则自动创建）。
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::Protocol(format!("failed to serialize known_hosts: {e}")))?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// 校验或首次固定主机公钥指纹。
    pub fn verify_or_pin(
        &mut self,
        host: &str,
        port: u16,
        public_key_der: &[u8],
    ) -> Result<HostKeyStatus> {
        let id = host_key_id(host, port);
        let fingerprint = compute_fingerprint_sha256(public_key_der);
        let now = now_unix_secs();

        if let Some(entry) = self.hosts.get_mut(&id) {
            if entry.fingerprint_sha256 == fingerprint {
                entry.last_seen_unix = now;
                return Ok(HostKeyStatus::TrustedMatch { fingerprint });
            }
            return Err(CoreError::Auth(format!(
                "HOST KEY CHANGED for {id}! pinned={} received={fingerprint}. \
                 Possible MITM attack or host OS reinstall.",
                entry.fingerprint_sha256
            )));
        }

        self.hosts.insert(
            id,
            HostKeyEntry {
                fingerprint_sha256: fingerprint.clone(),
                first_seen_unix: now,
                last_seen_unix: now,
            },
        );
        Ok(HostKeyStatus::TrustedNew { fingerprint })
    }

    /// 在用户显式确认后替换已固定的主机公钥。
    pub fn replace_key(&mut self, host: &str, port: u16, public_key_der: &[u8]) -> String {
        let id = host_key_id(host, port);
        let fingerprint = compute_fingerprint_sha256(public_key_der);
        let now = now_unix_secs();
        self.hosts.insert(
            id,
            HostKeyEntry {
                fingerprint_sha256: fingerprint.clone(),
                first_seen_unix: now,
                last_seen_unix: now,
            },
        );
        fingerprint
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tofu_pins_matches_and_warns_on_change() {
        let mut store = KnownHostsStore::default();
        let key_v1 = b"mock-rsa-spki-der-v1";
        let key_v2 = b"mock-rsa-spki-der-v2";

        let s1 = store.verify_or_pin("Mac.local", 5900, key_v1).unwrap();
        assert!(matches!(s1, HostKeyStatus::TrustedNew { .. }));

        let s2 = store.verify_or_pin("mac.local", 5900, key_v1).unwrap();
        assert!(matches!(s2, HostKeyStatus::TrustedMatch { .. }));

        let err = store.verify_or_pin("mac.local", 5900, key_v2).unwrap_err();
        assert!(err.to_string().contains("HOST KEY CHANGED"));

        store.replace_key("mac.local", 5900, key_v2);
        let s3 = store.verify_or_pin("mac.local", 5900, key_v2).unwrap();
        assert!(matches!(s3, HostKeyStatus::TrustedMatch { .. }));
    }
}
