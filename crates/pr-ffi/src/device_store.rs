//! 本地设备库 JSON 持久化（零明文凭据：密码/私钥仅由系统钥匙串保存）。

use std::path::Path;

use pr_core::{CoreError, ProtocolKind, Result};
use serde::{Deserialize, Serialize};

/// 与 Flutter `RemoteDevice` 对应的设备配置记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub protocol: ProtocolKind,
    pub username: Option<String>,
    pub group: String,
    /// Android / AMD 显卡默认开启，强制协商 H.264 4:2:0（payload 123）。
    pub h264_only: bool,
}

/// 持久化设备库存储（JSON）。
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStore {
    pub devices: Vec<DeviceProfile>,
}

impl DeviceStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| CoreError::Protocol(format!("invalid device store JSON: {e}")))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::Protocol(format!("failed to serialize device store: {e}")))?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// 新增或按 `id` 覆盖更新设备记录。
    pub fn upsert(&mut self, profile: DeviceProfile) {
        if let Some(existing) = self.devices.iter_mut().find(|d| d.id == profile.id) {
            *existing = profile;
        } else {
            self.devices.push(profile);
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != id);
        self.devices.len() != before
    }

    pub fn filter_by_protocol(&self, protocol: ProtocolKind) -> Vec<&DeviceProfile> {
        self.devices
            .iter()
            .filter(|d| d.protocol == protocol)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_store_upsert_filter_remove_and_roundtrip_json() {
        let mut store = DeviceStore::new();
        let mac = DeviceProfile {
            id: "mac-1".into(),
            name: "Studio Mac".into(),
            host: "mac.local".into(),
            port: 5900,
            protocol: ProtocolKind::AppleScreenSharing,
            username: Some("dev".into()),
            group: "办公室".into(),
            h264_only: true,
        };
        store.upsert(mac.clone());
        let mut updated = mac;
        updated.name = "Studio Mac mini".into();
        store.upsert(updated);
        assert_eq!(store.devices.len(), 1);
        assert_eq!(store.devices[0].name, "Studio Mac mini");

        store.upsert(DeviceProfile {
            id: "win-1".into(),
            name: "Win11 PC".into(),
            host: "192.168.1.20".into(),
            port: 3389,
            protocol: ProtocolKind::Rdp,
            username: Some("alice".into()),
            group: "办公室".into(),
            h264_only: true,
        });
        assert_eq!(
            store
                .filter_by_protocol(ProtocolKind::AppleScreenSharing)
                .len(),
            1
        );

        let path = std::env::temp_dir().join(format!(
            "p2p-remote-device-store-{}.json",
            std::process::id()
        ));
        store.save(&path).unwrap();
        let loaded = DeviceStore::load(&path).unwrap();
        assert_eq!(loaded, store);
        let _ = std::fs::remove_file(&path);

        assert!(store.remove("mac-1"));
        assert!(!store.remove("mac-1"));
        assert_eq!(store.devices.len(), 1);
    }
}
