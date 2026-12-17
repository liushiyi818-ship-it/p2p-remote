//! 局域网 mDNS / Bonjour 服务发现（M1-9：`_rfb._tcp.local.`、`_rdp._tcp.local.`）。
//! 基于纯 Rust `mdns-sd`（Apache-2.0 OR MIT）。

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};
use pr_core::{CoreError, ProtocolKind, Result};

pub const SERVICE_RFB_TCP: &str = "_rfb._tcp.local.";
pub const SERVICE_RDP_TCP: &str = "_rdp._tcp.local.";

/// 局域网发现的远程主机记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub instance_name: String,
    pub hostname: String,
    pub port: u16,
    pub service_type: String,
    pub protocol: ProtocolKind,
}

impl DiscoveredHost {
    pub fn from_service(
        instance_name: impl Into<String>,
        hostname: impl Into<String>,
        port: u16,
        service_type: impl Into<String>,
    ) -> Option<Self> {
        let st = service_type.into();
        let protocol = match st.as_str() {
            SERVICE_RFB_TCP => ProtocolKind::AppleScreenSharing,
            SERVICE_RDP_TCP => ProtocolKind::Rdp,
            _ => return None,
        };
        Some(Self {
            instance_name: instance_name.into(),
            hostname: hostname.into(),
            port,
            service_type: st,
            protocol,
        })
    }
}

/// 按 `service_type + instance_name` 去重的局域网主机缓存。
#[derive(Debug, Default, Clone)]
pub struct DiscoveryCache {
    entries: BTreeMap<(String, String), DiscoveredHost>,
}

impl DiscoveryCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, host: DiscoveredHost) {
        let key = (host.service_type.clone(), host.instance_name.clone());
        self.entries.insert(key, host);
    }

    pub fn remove(&mut self, service_type: &str, instance_name: &str) -> bool {
        self.entries
            .remove(&(service_type.to_string(), instance_name.to_string()))
            .is_some()
    }

    pub fn list(&self) -> Vec<&DiscoveredHost> {
        self.entries.values().collect()
    }

    pub fn filter_by_protocol(&self, protocol: ProtocolKind) -> Vec<&DiscoveredHost> {
        self.entries
            .values()
            .filter(|h| h.protocol == protocol)
            .collect()
    }
}

/// 主动在局域网扫描 `_rfb._tcp.local.` 与 `_rdp._tcp.local.` 服务。
pub async fn discover_lan(timeout: Duration) -> Result<Vec<DiscoveredHost>> {
    let daemon = ServiceDaemon::new()
        .map_err(|e| CoreError::Protocol(format!("failed to start mDNS daemon: {e}")))?;

    let rfb_rx = daemon
        .browse(SERVICE_RFB_TCP)
        .map_err(|e| CoreError::Protocol(format!("failed to browse {SERVICE_RFB_TCP}: {e}")))?;
    let rdp_rx = daemon
        .browse(SERVICE_RDP_TCP)
        .map_err(|e| CoreError::Protocol(format!("failed to browse {SERVICE_RDP_TCP}: {e}")))?;

    let deadline = Instant::now() + timeout;
    let mut cache = DiscoveryCache::new();

    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let slice = remaining.min(Duration::from_millis(100));

        tokio::select! {
            ev = rfb_rx.recv_async() => {
                if let Ok(ServiceEvent::ServiceResolved(info)) = ev {
                    if let Some(host) = DiscoveredHost::from_service(
                        info.get_fullname(),
                        info.get_hostname(),
                        info.get_port(),
                        SERVICE_RFB_TCP,
                    ) {
                        cache.upsert(host);
                    }
                }
            }
            ev = rdp_rx.recv_async() => {
                if let Ok(ServiceEvent::ServiceResolved(info)) = ev {
                    if let Some(host) = DiscoveredHost::from_service(
                        info.get_fullname(),
                        info.get_hostname(),
                        info.get_port(),
                        SERVICE_RDP_TCP,
                    ) {
                        cache.upsert(host);
                    }
                }
            }
            _ = tokio::time::sleep(slice) => {}
        }
    }

    let _ = daemon.shutdown();
    Ok(cache.list().into_iter().cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_cache_deduplicates_and_filters() {
        let mut cache = DiscoveryCache::new();
        let mac =
            DiscoveredHost::from_service("Mac mini", "mac.local", 5900, SERVICE_RFB_TCP).unwrap();
        let win =
            DiscoveredHost::from_service("Win11 PC", "win.local", 3389, SERVICE_RDP_TCP).unwrap();
        assert!(
            DiscoveredHost::from_service("Other", "x.local", 80, "_http._tcp.local.").is_none()
        );

        cache.upsert(mac.clone());
        cache.upsert(mac);
        cache.upsert(win);

        assert_eq!(cache.list().len(), 2);
        assert_eq!(
            cache
                .filter_by_protocol(ProtocolKind::AppleScreenSharing)
                .len(),
            1
        );
        assert_eq!(cache.filter_by_protocol(ProtocolKind::Rdp).len(), 1);
    }
}
